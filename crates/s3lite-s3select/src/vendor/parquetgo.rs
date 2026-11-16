//! vendor shim `parquetgo` (owner: G3) -- github.com/fraugster/parquet-go (FileReader / NextRow / Columns) over
//! the `parquet` crate (v53) record API. The whole input is read into memory; nested groups are flattened to
//! "a.b.c" column names (like parquet-go FlatName); lists/maps are surfaced as `Value::Array` / `Value::Map`.
//! TODO(port): raw physical values (INT96, unsigned ints, decimals) go through the high-level Row API conversions.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use crate::prelude::*;
use crate::internal::s3select::sql;
use ::parquet::file::reader::{FileReader as PqFileReader, SerializedFileReader};
use ::parquet::record::{Field, Row};
use std::io::{Read, Seek, SeekFrom};

/// The generated thrift types (`github.com/fraugster/parquet-go/parquet`) that callers inspect.
pub mod parquet {
    use super::*;

    pub type ConvertedType = i32;
    pub const ConvertedType_UTF8: ConvertedType = 0;
    pub const ConvertedType_MAP: ConvertedType = 1;
    pub const ConvertedType_MAP_KEY_VALUE: ConvertedType = 2;
    pub const ConvertedType_LIST: ConvertedType = 3;
    pub const ConvertedType_ENUM: ConvertedType = 4;
    pub const ConvertedType_DECIMAL: ConvertedType = 5;
    pub const ConvertedType_DATE: ConvertedType = 6;
    pub const ConvertedType_TIME_MILLIS: ConvertedType = 7;
    pub const ConvertedType_TIME_MICROS: ConvertedType = 8;
    pub const ConvertedType_TIMESTAMP_MILLIS: ConvertedType = 9;
    pub const ConvertedType_TIMESTAMP_MICROS: ConvertedType = 10;
    pub const ConvertedType_UINT_8: ConvertedType = 11;
    pub const ConvertedType_UINT_16: ConvertedType = 12;
    pub const ConvertedType_UINT_32: ConvertedType = 13;
    pub const ConvertedType_UINT_64: ConvertedType = 14;
    pub const ConvertedType_INT_8: ConvertedType = 15;
    pub const ConvertedType_INT_16: ConvertedType = 16;
    pub const ConvertedType_INT_32: ConvertedType = 17;
    pub const ConvertedType_INT_64: ConvertedType = 18;
    pub const ConvertedType_JSON: ConvertedType = 19;
    pub const ConvertedType_BSON: ConvertedType = 20;
    pub const ConvertedType_INTERVAL: ConvertedType = 21;

    /// TimeUnit union.
    #[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
    pub struct TimeUnit {
        pub kind: i32, // 0 = none, 1 = MILLIS, 2 = MICROS, 3 = NANOS
    }
    impl TimeUnit {
        pub fn IsSetMILLIS(&self) -> bool { self.kind == 1 }
        pub fn IsSetMICROS(&self) -> bool { self.kind == 2 }
        pub fn IsSetNANOS(&self) -> bool { self.kind == 3 }
    }

    #[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
    pub struct TimestampType {
        pub IsAdjustedToUTC: bool,
        pub Unit: TimeUnit,
    }

    /// LogicalType union (only the members callers look at).
    #[derive(Debug, Clone, Default)]
    pub struct LogicalType {
        pub DATE: bool,
        pub TIMESTAMP: Option<TimestampType>,
        pub STRING: bool,
    }
    impl LogicalType {
        pub fn IsSetDATE(&self) -> bool { self.DATE }
        pub fn IsSetSTRING(&self) -> bool { self.STRING }
        pub fn IsSetTIMESTAMP(&self) -> bool { self.TIMESTAMP.is_some() }
        pub fn GetTIMESTAMP(&self) -> Option<TimestampType> { self.TIMESTAMP }
    }

    /// SchemaElement - leaf column annotations.
    #[derive(Debug, Clone, Default)]
    pub struct SchemaElement {
        pub Name: String,
        pub ConvertedType: Option<ConvertedType>,
        pub LogicalType: Option<LogicalType>,
    }
    impl SchemaElement {
        pub fn GetLogicalType(&self) -> Option<LogicalType> { self.LogicalType.clone() }
        pub fn GetConvertedType(&self) -> ConvertedType { self.ConvertedType.unwrap_or(0) }
        pub fn IsSetConvertedType(&self) -> bool { self.ConvertedType.is_some() }
        pub fn IsSetLogicalType(&self) -> bool { self.LogicalType.is_some() }
    }
}

/// Value is a decoded cell value (parquet-go returns interface{}: []byte, bool, int32, int64, [12]byte, float32, float64, ...).
#[derive(Debug, Clone)]
pub enum Value {
    Null,
    Bool(bool),
    Int32(i32),
    Int64(i64),
    Int96([u8; 12]),
    Float32(f32),
    Float64(f64),
    Bytes(Vec<u8>),
    Array(Vec<Value>),
    Map(Vec<(Value, Value)>),
}

impl Value {
    /// Generic conversion into the s3select `sql.any` representation (no annotations applied).
    pub fn to_any(&self) -> sql::any {
        match self {
            Value::Null => None,
            Value::Bool(b) => Some(Arc::new(*b)),
            Value::Int32(v) => Some(Arc::new(*v as i64)),
            Value::Int64(v) => Some(Arc::new(*v)),
            Value::Int96(v) => Some(Arc::new(String::from_utf8_lossy(&v[..]).into_owned())),
            Value::Float32(v) => Some(Arc::new(*v as f64)),
            Value::Float64(v) => Some(Arc::new(*v)),
            Value::Bytes(v) => Some(Arc::new(String::from_utf8_lossy(v).into_owned())),
            Value::Array(vs) => {
                let a: Vec<sql::any> = vs.iter().map(|v| v.to_any()).collect();
                Some(Arc::new(a))
            }
            Value::Map(kv) => {
                let a: Vec<(sql::any, sql::any)> = kv.iter().map(|(k, v)| (k.to_any(), v.to_any())).collect();
                Some(Arc::new(a))
            }
        }
    }
}

/// Column describes a leaf column of the schema.
#[derive(Debug, Clone)]
pub struct Column {
    flatName: String,
    element: Option<parquet::SchemaElement>,
}

impl Column {
    /// FlatName returns the dotted path of the column.
    pub fn FlatName(&self) -> String {
        self.flatName.clone()
    }
    /// Element returns the schema element (annotations) of the column.
    pub fn Element(&self) -> Option<&parquet::SchemaElement> {
        self.element.as_ref()
    }
    pub fn Name(&self) -> String {
        self.flatName.rsplit('.').next().unwrap_or("").to_string()
    }
}

/// FileReader is used to read data from a parquet file.
pub struct FileReader {
    columns: Vec<Column>,
    rows: std::vec::IntoIter<Result<HashMap<String, Value>>>,
    numRows: i64,
}

/// NewFileReader creates a new FileReader from a seekable reader (the whole content is loaded into memory).
// Takes `&mut R`: reading and seeking an io.ReadSeeker needs exclusive access.
pub fn NewFileReader<R: Read + Seek + ?Sized>(r: &mut R) -> Result<FileReader> {
    r.seek(SeekFrom::Start(0))?;
    let mut buf = Vec::new();
    r.read_to_end(&mut buf)?;
    NewFileReaderFromBytes(buf)
}

/// NewFileReaderFromBytes decodes the whole file. The decoder of the `parquet` crate indexes into pages it has not
/// validated, so a damaged file can panic it: that is reported as an error of the request, not a panic of the caller.
pub fn NewFileReaderFromBytes(buf: Vec<u8>) -> Result<FileReader> {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| loadFile(buf))) {
        Ok(r) => r,
        Err(_) => Err(anyhow!("parquet: damaged file (a page could not be decoded)")),
    }
}

fn loadFile(buf: Vec<u8>) -> Result<FileReader> {
    let reader = SerializedFileReader::new(Bytes::from(buf))?;
    let md = reader.metadata();
    let descr = md.file_metadata().schema_descr();
    let mut columns = Vec::new();
    for c in descr.columns() {
        let flat = c.path().parts().join(".");
        let t = c.self_type();
        let info = t.get_basic_info();
        let ct: Option<i32> = {
            let ct = info.converted_type();
            if ct == ::parquet::basic::ConvertedType::NONE { None } else { Some(convertedTypeNum(ct)) }
        };
        let lt = info.logical_type().and_then(|l| convertLogical(&l));
        columns.push(Column { flatName: flat, element: Some(parquet::SchemaElement { Name: c.name().to_string(), ConvertedType: ct, LogicalType: lt }) });
    }
    let numRows = md.file_metadata().num_rows();
    let mut out: Vec<Result<HashMap<String, Value>>> = Vec::new();
    match reader.get_row_iter(None) {
        Ok(iter) => {
            for row in iter {
                match row {
                    Ok(row) => {
                        let mut m = HashMap::new();
                        flattenRow("", &row, &mut m);
                        out.push(Ok(m));
                    }
                    // a damaged page keeps failing at the same place: the first error ends the scan (the iterator
                    // would otherwise yield it forever and the loop would grow `out` until the process runs out of memory)
                    Err(e) => {
                        out.push(Err(e.into()));
                        break;
                    }
                }
            }
        }
        Err(e) => return Err(e.into()),
    }
    Ok(FileReader { columns, rows: out.into_iter(), numRows })
}

impl FileReader {
    /// Columns returns the leaf columns of the schema.
    pub fn Columns(&self) -> Vec<Column> {
        self.columns.clone()
    }

    /// NumRows returns the number of rows in the file.
    pub fn NumRows(&self) -> i64 {
        self.numRows
    }

    /// NextRow reads the next row as a map flatName -> value; at the end returns io.EOF.
    pub fn NextRow(&mut self) -> Result<HashMap<String, Value>> {
        match self.rows.next() {
            Some(r) => r,
            None => Err(anyhow::Error::new(s3lite_errkit::StreamEnd)),
        }
    }

    pub fn PreLoad(&mut self) -> Result<()> {
        Ok(())
    }

    pub fn SkipRowGroup(&mut self) {}
}

fn flattenRow(prefix: &str, row: &Row, out: &mut HashMap<String, Value>) {
    for (name, field) in row.get_column_iter() {
        let key = if prefix.is_empty() { name.clone() } else { format!("{}.{}", prefix, name) };
        match field {
            Field::Group(g) => flattenRow(&key, g, out),
            f => {
                out.insert(key, convertField(f));
            }
        }
    }
}

fn convertField(f: &Field) -> Value {
    match f {
        Field::Null => Value::Null,
        Field::Bool(b) => Value::Bool(*b),
        Field::Byte(v) => Value::Int32(*v as i32),
        Field::Short(v) => Value::Int32(*v as i32),
        Field::Int(v) => Value::Int32(*v),
        Field::Long(v) => Value::Int64(*v),
        Field::UByte(v) => Value::Int32(*v as i32),
        Field::UShort(v) => Value::Int32(*v as i32),
        Field::UInt(v) => Value::Int32(*v as i32),
        Field::ULong(v) => Value::Int64(*v as i64),
        Field::Float(v) => Value::Float32(*v),
        Field::Double(v) => Value::Float64(*v),
        Field::Str(s) => Value::Bytes(s.as_bytes().to_vec()),
        Field::Bytes(b) => Value::Bytes(b.data().to_vec()),
        Field::Date(d) => Value::Int32(*d),
        Field::TimestampMillis(t) => Value::Int64(*t),
        Field::TimestampMicros(t) => Value::Int64(*t),
        Field::Decimal(d) => Value::Bytes(d.data().to_vec()),
        Field::Group(g) => {
            let mut m = HashMap::new();
            flattenRow("", g, &mut m);
            Value::Array(m.into_values().collect())
        }
        Field::ListInternal(l) => Value::Array(l.elements().iter().map(convertField).collect()),
        Field::MapInternal(m) => Value::Map(m.entries().iter().map(|(k, v)| (convertField(k), convertField(v))).collect()),
        _ => Value::Null,
    }
}

fn convertLogical(l: &::parquet::basic::LogicalType) -> Option<parquet::LogicalType> {
    use ::parquet::basic::LogicalType as L;
    match l {
        L::Date => Some(parquet::LogicalType { DATE: true, ..Default::default() }),
        L::String => Some(parquet::LogicalType { STRING: true, ..Default::default() }),
        L::Timestamp { is_adjusted_to_u_t_c, unit } => {
            use ::parquet::format::TimeUnit as U;
            let kind = match unit {
                U::MILLIS(_) => 1,
                U::MICROS(_) => 2,
                U::NANOS(_) => 3,
            };
            Some(parquet::LogicalType { TIMESTAMP: Some(parquet::TimestampType { IsAdjustedToUTC: *is_adjusted_to_u_t_c, Unit: parquet::TimeUnit { kind } }), ..Default::default() })
        }
        _ => None,
    }
}

fn convertedTypeNum(ct: ::parquet::basic::ConvertedType) -> i32 {
    use ::parquet::basic::ConvertedType as C;
    match ct {
        C::NONE => 0,
        C::UTF8 => 0,
        C::MAP => 1,
        C::MAP_KEY_VALUE => 2,
        C::LIST => 3,
        C::ENUM => 4,
        C::DECIMAL => 5,
        C::DATE => 6,
        C::TIME_MILLIS => 7,
        C::TIME_MICROS => 8,
        C::TIMESTAMP_MILLIS => 9,
        C::TIMESTAMP_MICROS => 10,
        C::UINT_8 => 11,
        C::UINT_16 => 12,
        C::UINT_32 => 13,
        C::UINT_64 => 14,
        C::INT_8 => 15,
        C::INT_16 => 16,
        C::INT_32 => 17,
        C::INT_64 => 18,
        C::JSON => 19,
        C::BSON => 20,
        C::INTERVAL => 21,
    }
}
